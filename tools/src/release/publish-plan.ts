// Choose which draft releases to ship, and which stale drafts to drop.
//
// release.yml is the only workflow that flips a draft public. It runs after
// each green main ci, right after Release Please cuts any new tags and notes,
// plus on a schedule, so a missed or superseded run still converges. It
// builds nothing.
import { Failure } from "../lib/command.ts";
import { writeOutputs } from "../lib/actions.ts";
import { git } from "../lib/git.ts";
import { api, gh, ghLines } from "../lib/github.ts";
import { list, str, table, type Table } from "../lib/value.ts";
import { findValidation, type Receipt } from "../routing/receipt.ts";

export type Version = readonly [number, number, number];

export function compareVersions(left: Version, right: Version): number {
  return left[0] - right[0] || left[1] - right[1] || left[2] - right[2];
}

/**
 * Conclusion of the newest push run of `workflow` on main for `sha`.
 *
 * Anything else (a pull request, a different commit, a run still going) is
 * `pending`, so a draft is never shipped on the wrong evidence.
 */
export function validationState(runs: readonly unknown[], sha: string, workflow: string): string {
  const attempt = (run: Table): number => Number(run["run_attempt"] ?? 1);
  const [latest] = runs
    .map(table)
    .filter(
      (run) =>
        run["head_sha"] === sha &&
        run["head_branch"] === "main" &&
        run["event"] === "push" &&
        run["path"] === workflow,
    )
    .toSorted((a, b) => Number(b["id"]) - Number(a["id"]) || attempt(b) - attempt(a));
  if (latest === undefined || latest["status"] !== "completed") return "pending";
  return str(latest["conclusion"]) ?? "unknown";
}

// `vX.Y.Z` is phux; `<component>-vX.Y.Z` is every other release-please package.
const TAG = /^(?:([a-z0-9]+(?:-[a-z0-9]+)*)-)?v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const PENDING = new Set(["pending", "queued", "in_progress", "waiting", "requested"]);

export interface TagIdentity {
  readonly component: string;
  readonly version: Version;
}

export function parseTag(tag: string): TagIdentity | undefined {
  const match = TAG.exec(tag);
  if (match === null) return undefined;
  const version: Version = [Number(match[2]), Number(match[3]), Number(match[4])];
  return { component: match[1] ?? "phux", version };
}

export interface Release {
  readonly tag: string;
  readonly draft: boolean;
  readonly sha: string;
}

type Row = Release & TagIdentity;

export interface Plan {
  publish: string[];
  delete: string[];
  wait: boolean;
  fail: string | undefined;
  blocked: string;
}

export type CiState = (sha: string) => string;

function newest(rows: readonly Row[]): Row | undefined {
  return rows.reduce<Row | undefined>(
    (best, row) => (best && compareVersions(row.version, best.version) <= 0 ? best : row),
    undefined,
  );
}

/** Draft tags to delete, and each component's newest draft ahead of its published release. */
function partition(rows: readonly Row[]): { delete: string[]; candidates: Row[] } {
  const remove: string[] = [];
  const candidates: Row[] = [];
  for (const group of Map.groupBy(rows, (row) => row.component).values()) {
    const latest = newest(group.filter((row) => !row.draft))?.version;
    const vsPublished = (row: Row): number => (latest ? compareVersions(row.version, latest) : 1);
    const drafts = group.filter((row) => row.draft);
    remove.push(...drafts.filter((row) => vsPublished(row) < 0).map((row) => row.tag));
    const ahead = newest(drafts.filter((row) => vsPublished(row) > 0));
    if (ahead !== undefined) candidates.push(ahead);
  }
  return { delete: remove, candidates };
}

/**
 * Publish tags, draft tags to delete, and whether to wait or fail.
 *
 * `ciState(sha)` is a conclusion string, or `pending` when the ci run has not
 * finished. Tags that are not component versions (the moving `next`
 * prerelease, for one) are ignored.
 */
export function decide(
  releases: readonly Release[],
  ciState: CiState,
  options: { eventSha?: string | undefined; dispatchTag?: string | undefined } = {},
): Plan {
  const parsed: Row[] = releases.flatMap((release) => {
    const identity = parseTag(release.tag);
    return identity ? [{ ...release, ...identity }] : [];
  });
  const { delete: remove, candidates } = partition(parsed);
  const plan: Plan = { publish: [], delete: remove, wait: false, fail: undefined, blocked: "" };
  if (options.dispatchTag)
    return dispatchGate(plan, parsed, candidates, ciState, options.dispatchTag);
  if (options.eventSha) {
    eventGate(plan, candidates, ciState, options.eventSha);
    if (plan.wait || plan.fail !== undefined) return plan;
  }
  return reconcile(plan, candidates, ciState);
}

/** Ship a dispatched draft only when it is the newest and its own commit's ci is green. */
function dispatchGate(
  plan: Plan,
  parsed: readonly Row[],
  candidates: readonly Row[],
  ciState: CiState,
  tag: string,
): Plan {
  const selected = parsed.find((row) => row.tag === tag);
  if (selected === undefined) plan.fail = `no release named ${tag}`;
  else if (!selected.draft) return plan;
  else if (!candidates.includes(selected)) {
    plan.fail = `${tag} is older than the published ${selected.component} release`;
  } else {
    const state = ciState(selected.sha);
    if (state === "success") plan.publish = [tag];
    else plan.fail = `ci.yml or blood.yml is ${state} for ${selected.sha}; ${tag} stays a draft`;
  }
  return plan;
}

/**
 * Wait or fail on the event's own commit; on green, fall through to sweep
 * every candidate. GitHub keeps one pending run per concurrency group and
 * cancels the older one, so the publish run a draft waits on can vanish before
 * it starts; the sweep lets a later event recover it. A tag still ships only
 * on a green ci run for its own commit.
 */
function eventGate(plan: Plan, candidates: readonly Row[], ciState: CiState, sha: string): void {
  const mine = candidates.filter((row) => row.sha === sha);
  if (mine.length === 0) return;
  const state = ciState(sha);
  if (PENDING.has(state)) plan.wait = true;
  else if (state !== "success") {
    plan.fail = `ci.yml or blood.yml is ${state} for ${sha}; not publishing ${mine.map((row) => row.tag).join(", ")}`;
  }
}

/** A red run is never rerun, so nothing ships this draft by itself any more. Say so, and what ends it. */
function leftBehind(tag: string, why: string): string {
  const own = "gh workflow run agent-integration-release.yml -f dry_run=true -f tag=";
  const hand =
    parseTag(tag)?.component === "phux" ? "" : `, or its own workflow does: ${own}${tag}`;
  return `${tag} is left behind for good (${why}); its next version takes its place${hand}`;
}

function reconcile(plan: Plan, candidates: readonly Row[], ciState: CiState): Plan {
  const blocked: string[] = [];
  for (const row of candidates) {
    const state = ciState(row.sha);
    if (state === "success") plan.publish.push(row.tag);
    else if (!PENDING.has(state))
      blocked.push(leftBehind(row.tag, `ci.yml or blood.yml ${state} for ${row.sha}`));
  }
  plan.blocked = blocked.join("; ");
  return plan;
}

export function splitLanes(tags: readonly string[]): {
  phux: string;
  integration: string[];
} {
  const lanes = { phux: "", integration: [] as string[] };
  for (const tag of tags) {
    const component = parseTag(tag)?.component;
    if (component === "phux") lanes.phux = tag;
    else if (component !== undefined) lanes.integration.push(tag);
  }
  return lanes;
}

const CI_WORKFLOW = ".github/workflows/ci.yml";
const BLOOD_WORKFLOW = ".github/workflows/blood.yml";
const RUNE_MACOS_WORKFLOW = ".github/workflows/rune-macos.yml";
const RELEASE_BUILD_WORKFLOW = ".github/workflows/release-build.yml";

function pushRuns(repository: string, sha: string, file: string): unknown[] {
  const query = new URLSearchParams({ head_sha: sha, event: "push", per_page: "20" });
  return list(
    table(api.json(`repos/${repository}/actions/workflows/${file}/runs?${query.toString()}`))[
      "workflow_runs"
    ],
  );
}

function workflowConclusion(repository: string, sha: string, file: string, path: string): string {
  return validationState(pushRuns(repository, sha, file), sha, path);
}

/** ci.yml's, and once that is green blood.yml's: only it tries the terminal client and the desktop app. */
function ciConclusion(repository: string, sha: string): string {
  const ci = workflowConclusion(repository, sha, "ci.yml", CI_WORKFLOW);
  return ci === "success" ? workflowConclusion(repository, sha, "blood.yml", BLOOD_WORKFLOW) : ci;
}

function runeMacosConclusion(repository: string, sha: string): string {
  return workflowConclusion(repository, sha, "rune-macos.yml", RUNE_MACOS_WORKFLOW);
}

/** A cheap green workflow without its receipt is still unqualified. */
export function nativeReleaseProof(
  sha: string,
  state: string,
  qualified: boolean,
): { evidence: string; state: string } {
  return { evidence: sha, state: state === "success" && !qualified ? "pending" : state };
}

function runeMacosOn(repository: string, sha: string): { evidence: string; state: string } {
  const state = runeMacosConclusion(repository, sha);
  if (state !== "success") return nativeReleaseProof(sha, state, false);
  const receipt: Receipt = {
    schema: 2,
    tree: git(["rev-parse", "--verify", `${sha}^{tree}`]).trim(),
    workflow: RUNE_MACOS_WORKFLOW,
    coverage: "rune_ios",
  };
  return nativeReleaseProof(
    sha,
    state,
    findValidation(receipt, repository, undefined, sha) !== undefined,
  );
}

/**
 * Drop or hold tags whose rune-macos proof is missing. A pending or red
 * proof of the event's own commit stops the whole publish, the way ci does.
 * Any other draft stays a draft and is named on `blocked`.
 */
function ownNativeGate(
  plan: Plan,
  strictSha: string | undefined,
  lookup: (sha: string) => { evidence: string; state: string },
  shaOf: (tag: string) => string,
): Plan | undefined {
  if (strictSha === undefined) return undefined;
  const own = plan.publish.filter((tag) => shaOf(tag) === strictSha);
  if (own.length === 0) return undefined;
  const rune = lookup(strictSha);
  if (rune.state === "success") return undefined;
  if (PENDING.has(rune.state)) return { ...plan, publish: [], wait: true };
  return {
    ...plan,
    publish: [],
    fail: `rune-macos is ${rune.state} for ${rune.evidence}; not publishing ${own.join(", ")}`,
  };
}

/** Every published SHA needs exact native proof, regardless of its last diff or author. */
export function applyRuneGate(
  plan: Plan,
  strictSha: string | undefined,
  lookup: (sha: string) => { evidence: string; state: string },
  shaOf: (tag: string) => string,
): Plan {
  if (plan.fail !== undefined || plan.wait) return plan;
  const own = ownNativeGate(plan, strictSha, lookup, shaOf);
  if (own !== undefined) return own;
  const publish: string[] = [];
  const held: string[] = [];
  for (const tag of plan.publish) {
    const rune = lookup(shaOf(tag));
    if (rune.state === "success") publish.push(tag);
    else {
      const why = `rune-macos ${rune.state} for ${rune.evidence}`;
      held.push(
        PENDING.has(rune.state) ? `${tag} is still a draft (${why})` : leftBehind(tag, why),
      );
    }
  }
  const blocked = [plan.blocked, ...held].filter((note) => note !== "").join("; ");
  return { ...plan, publish, blocked };
}

/** Files of a run are kept for 14 days. */
const KEPT_MS = 13 * 24 * 60 * 60 * 1000;

/**
 * What release-build.yml has of `sha`: `wait` while it runs, the id of its run when that is green, and nothing
 * when release.yml has to build the files itself.
 */
export function builtAhead(
  runs: readonly unknown[],
  sha: string,
  now: number,
): { wait: boolean; run: string } {
  const state = validationState(runs, sha, RELEASE_BUILD_WORKFLOW);
  const own = runs.map(table).filter((run) => run["head_sha"] === sha);
  if (state === "pending") return { wait: own.length > 0, run: "" };
  const [latest] = own.toSorted((a, b) => Number(b["id"]) - Number(a["id"]));
  const fresh = now - Date.parse(str(latest?.["updated_at"]) ?? "") < KEPT_MS;
  return { wait: false, run: state === "success" && fresh ? String(latest?.["id"]) : "" };
}

/** How release.yml's scheduled plan treats one draft. */
export type DraftFate =
  /** The plan would publish it now: ci.yml and full rune-macos proof are green on its commit. */
  | "ship"
  /** The newest draft of its component, but ci.yml or rune-macos has not proved its commit. */
  | "held"
  /** Not the component's newest draft ahead of its published release; the plan never ships it. */
  | "superseded";

/**
 * Classify every draft the way the scheduled `plan` job does, reusing `decide`
 * and `applyRuneGate` without publishing or deleting anything. Drafts that are
 * not component versions (the moving `next` prerelease, for one) are left out.
 */
export function draftFates(
  releases: readonly Release[],
  ciState: CiState,
  rune: (sha: string) => { evidence: string; state: string },
): Map<string, DraftFate> {
  const shaOf = (tag: string): string => releases.find((release) => release.tag === tag)?.sha ?? "";
  // With every commit green, the plan's publish list is exactly its candidates.
  const candidates = new Set(decide(releases, () => "success").publish);
  const plan = applyRuneGate(decide(releases, ciState), undefined, rune, shaOf);
  const ship = new Set(plan.publish);
  const fates = new Map<string, DraftFate>();
  for (const release of releases) {
    if (!release.draft || parseTag(release.tag) === undefined) continue;
    if (ship.has(release.tag)) fates.set(release.tag, "ship");
    else fates.set(release.tag, candidates.has(release.tag) ? "held" : "superseded");
  }
  return fates;
}

/** `draftFates` from GitHub's current state, reading the same evidence as the plan job. */
export function scheduledDraftFates(repository: string): Map<string, DraftFate> {
  return draftFates(
    releases(repository),
    (commit) => ciConclusion(repository, commit),
    (commit) => runeMacosOn(repository, commit),
  );
}

const tagSha = (tag: string): string =>
  git(["rev-parse", "--verify", `refs/tags/${tag}^{commit}`], process.cwd()).trim();

function releases(repository: string): Release[] {
  const jq = ".[] | {tag:.tag_name,draft:.draft}";
  return ghLines(["api", `repos/${repository}/releases`, "--paginate", "--jq", jq])
    .map(table)
    .map((row) => ({ tag: str(row["tag"]) ?? "", draft: row["draft"] === true }))
    .filter((row) => parseTag(row.tag) !== undefined)
    .map((row) => ({ ...row, sha: tagSha(row.tag) }));
}

/** release.yml's `plan` job: env in, Actions outputs out. */
export function main(): number {
  const env = process.env;
  const repository = env["GITHUB_REPOSITORY"];
  if (!repository) throw new Failure("GITHUB_REPOSITORY is unset");
  const dispatch = (env["DISPATCH_TAG"] ?? "").trim();
  const sha = (env["EVENT_SHA"] ?? "").trim();
  const eventSha =
    env["GITHUB_EVENT_NAME"] === "workflow_run" && sha && !dispatch ? sha : undefined;

  const decided = decide(releases(repository), (commit) => ciConclusion(repository, commit), {
    eventSha,
    dispatchTag: dispatch || undefined,
  });
  const strict =
    eventSha ?? (dispatch && decided.fail === undefined ? tagSha(dispatch) : undefined);
  const waitingOnCi = decided.wait;
  const plan = applyRuneGate(decided, strict, (commit) => runeMacosOn(repository, commit), tagSha);
  for (const tag of plan.delete) {
    gh(["release", "delete", tag, "--repo", repository, "--yes"]);
    console.log(`deleted superseded draft ${tag}`);
  }
  if (plan.fail !== undefined) {
    console.error(`::error::${plan.fail}`);
    return 1;
  }

  const lanes = splitLanes(plan.publish);
  const built = lanes.phux
    ? builtAhead(
        pushRuns(repository, tagSha(lanes.phux), "release-build.yml"),
        tagSha(lanes.phux),
        Date.now(),
      )
    : { wait: false, run: "" };
  // The integrations may need the phux of their train, so they wait with it.
  if (built.wait) {
    console.log(`the files of ${lanes.phux} are being built; publish retries when that ends`);
    return 0;
  }
  writeOutputs({
    phux_tag: lanes.phux,
    built: built.run,
    integration_tags: JSON.stringify(lanes.integration),
  });
  if (waitingOnCi)
    console.log(`ci.yml still running for ${eventSha}; publish retries when it ends`);
  else if (plan.wait) console.log("rune-macos still running; publish retries when it ends");
  else console.log(`publishing ${plan.publish.join(", ") || "nothing"}`);
  if (plan.blocked) console.log(`::warning::${plan.blocked}`);
  return 0;
}
