// A main push skips ci when a pull request or a merge group already validated
// the identical tree with the same lane coverage. Their aggregate uploads the
// receipt; the push's plan looks it up. The merge queue fast-forwards main to
// the group's own commit, so that push always finds its tree. Receipts are metadata, never
// executable artifacts, and any API failure is a cache miss.
import { lstatSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, parse } from "node:path";
import { describe } from "../lib/command.ts";
import { api, gh } from "../lib/github.ts";
import { deepEqual, list, str, table, type Table } from "../lib/value.ts";

export interface Receipt extends Table {
  readonly schema: number;
  readonly tree: string;
  readonly workflow: string;
  /**
   * CI coverage is PR lanes plus linux-aarch64/packaging when qualified, never Apple.
   * Native setup/icount remain mandatory on main even when a PR receipt matches.
   * Apple qualification has its own workflow receipt.
   */
  readonly coverage: string;
}

/**
 * Content-addressed receipt for metadata-only qualification reuse.
 * Bound to a canonical Rune source-content hash rather than a raw git tree SHA;
 * uploaded only by runs that actually executed the native build legs.
 */
export interface ContentReceipt extends Table {
  readonly schema: number;
  readonly content_hash: string;
  readonly workflow: string;
  readonly coverage: string;
}

/** GitHub as the lookup reads it; tests stand in a fake. */
export interface Source {
  json(path: string): unknown;
  /** Extract run `runId`'s artifact `name` into the empty directory `dir`. */
  download(runId: string, name: string, dir: string): void;
}

function ghSource(repository: string): Source {
  return {
    json: (path) => api.json(path),
    download(runId, name, dir) {
      gh(["run", "download", runId, "--repo", repository, "--name", name, "--dir", dir], 30_000);
    },
  };
}

export function artifactName(receipt: Receipt): string {
  return `validation-${parse(receipt.workflow).name}-${receipt.tree}`;
}

export function contentArtifactName(receipt: ContentReceipt): string {
  return `validation-content-${parse(receipt.workflow).name}-${receipt.content_hash}`;
}

function childMatchesTree(
  run: Table,
  repository: string,
  workflow: string,
  expectedTree: string,
  source: Source,
): boolean {
  if (run["path"] === workflow) return true;
  // A reusable workflow's run is recorded under its caller. Only ci's
  // queue or release-PR run can attest its required Rune Apple child; all other
  // workflows/events still need their own path. The immutable tree and
  // exact receipt coverage are checked below, never inferred from a label.
  if (
    workflow !== ".github/workflows/rune-macos.yml" ||
    !["merge_group", "pull_request"].includes(String(run["event"])) ||
    run["path"] !== ".github/workflows/ci.yml"
  )
    return false;
  return list(run["referenced_workflows"])
    .map(table)
    .some((child) => {
      if (!(str(child["path"]) ?? "").startsWith(`${repository}/${workflow}@`)) return false;
      const childSha = str(child["sha"]);
      if (childSha === undefined) return false;
      if (childSha === run["head_sha"]) return true;
      // On pull_request events, GitHub runs reusable workflows from the
      // synthetic refs/pull/N/merge commit rather than head_sha. Bind that
      // child commit's immutable tree to expectedTree before trusting it.
      if (run["event"] !== "pull_request") return false;
      const childCommit = source.json(`repos/${repository}/git/commits/${childSha}`);
      return table(table(childCommit)["tree"])["sha"] === expectedTree;
    });
}

function trustedEvent(run: Table, pushSha: string | undefined): boolean {
  if (pushSha !== undefined) {
    return run["event"] === "push" && run["head_branch"] === "main" && run["head_sha"] === pushSha;
  }
  return run["event"] === "pull_request" || run["event"] === "merge_group";
}

function trustedRun(
  run: Table,
  repository: string,
  workflow: string,
  expectedTree: string,
  source: Source,
  pushSha: string | undefined,
): boolean {
  return (
    run["conclusion"] === "success" &&
    trustedEvent(run, pushSha) &&
    childMatchesTree(run, repository, workflow, expectedTree, source) &&
    typeof run["head_sha"] === "string" &&
    table(run["head_repository"])["full_name"] === repository &&
    table(run["repository"])["full_name"] === repository
  );
}

/** The receipt in the run's artifact, when that holds exactly a small `receipt.json`. */
function downloadReceipt(source: Source, runId: string, name: string): unknown {
  const dir = mkdtempSync(join(tmpdir(), "validation-receipt-"));
  try {
    source.download(runId, name, dir);
    const path = join(dir, "receipt.json");
    if (readdirSync(dir).join("/") !== "receipt.json") return undefined;
    const stat = lstatSync(path);
    return stat.isFile() && stat.size <= 4096 ? JSON.parse(readFileSync(path, "utf8")) : undefined;
  } catch (error) {
    // A failed download (an artifact-storage 503, say) is no proof, not a crash:
    // the release plan then holds the draft instead of failing the run.
    console.error(`Validation receipt download failed; no proof: ${describe(error)}`);
    return undefined;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function matches(
  artifact: Table,
  expected: Receipt,
  repository: string,
  source: Source,
  pushSha: string | undefined,
): boolean {
  const size = artifact["size_in_bytes"] ?? 0;
  const runId = table(artifact["workflow_run"])["id"];
  if (artifact["expired"] || typeof size !== "number" || size > 65536) return false;
  if (typeof runId !== "number") return false;
  const run = table(source.json(`repos/${repository}/actions/runs/${runId}`));
  if (!trustedRun(run, repository, expected.workflow, expected.tree, source, pushSha)) return false;
  // Artifact JSON is not provenance. Bind it to the source run's immutable
  // commit through GitHub's Git database, including the workflow implementation
  // in that tree. For PRs this deliberately requires the head tree to equal
  // the tested merge tree; a stale PR base is a safe cache miss. A merge
  // group's head is the commit it tested.
  const commit = source.json(`repos/${repository}/git/commits/${String(run["head_sha"])}`);
  if (table(table(commit)["tree"])["sha"] !== expected.tree) return false;
  return deepEqual(downloadReceipt(source, String(runId), artifactName(expected)), expected);
}

/**
 * The run that validated this exact tree/workflow/coverage.
 * Normally reuse only PR/queue evidence. A release supplies pushSha to require
 * a main push on that exact commit instead; a dispatch or another SHA cannot substitute.
 */
export function findValidation(
  expected: Receipt,
  repository: string,
  source = ghSource(repository),
  pushSha?: string,
): number | undefined {
  const path = `repos/${repository}/actions/artifacts?name=${artifactName(expected)}&per_page=100`;
  const artifacts = list(table(source.json(path))["artifacts"]).map(table);
  const found = artifacts.find((artifact) =>
    matches(artifact, expected, repository, source, pushSha),
  );
  return found === undefined ? undefined : Number(table(found["workflow_run"])["id"]);
}

/** Whether a PR or merge group already validated `receipt`; failures are a miss. */
export function alreadyValidated(receipt: Receipt, repository: string): boolean {
  try {
    const run = findValidation(receipt, repository);
    if (run !== undefined) console.error(`Identical tree already validated by workflow run ${run}`);
    return run !== undefined;
  } catch (error) {
    console.error(`Validation receipt unavailable; running checks: ${describe(error)}`);
    return false;
  }
}

function trustedContentRun(
  run: Table,
  repository: string,
  expected: ContentReceipt,
  hashOf: (sha: string) => string | undefined,
): boolean {
  if (
    run["conclusion"] !== "success" ||
    typeof run["head_sha"] !== "string" ||
    table(run["head_repository"])["full_name"] !== repository ||
    table(run["repository"])["full_name"] !== repository
  )
    return false;
  const headSha = run["head_sha"];
  if (run["event"] === "push") {
    return (
      run["head_branch"] === "main" &&
      run["path"] === expected.workflow &&
      hashOf(headSha) === expected.content_hash
    );
  }
  if (
    expected.workflow !== ".github/workflows/rune-macos.yml" ||
    !["merge_group", "pull_request"].includes(String(run["event"])) ||
    run["path"] !== ".github/workflows/ci.yml"
  )
    return false;
  if (hashOf(headSha) !== expected.content_hash) return false;
  return list(run["referenced_workflows"])
    .map(table)
    .some((child) => {
      if (!(str(child["path"]) ?? "").startsWith(`${repository}/${expected.workflow}@`))
        return false;
      const childSha = str(child["sha"]);
      if (childSha === undefined) return false;
      if (childSha === headSha) return true;
      return run["event"] === "pull_request" && hashOf(childSha) === expected.content_hash;
    });
}

function matchesContent(
  artifact: Table,
  expected: ContentReceipt,
  repository: string,
  hashOf: (sha: string) => string | undefined,
  source: Source,
): boolean {
  const size = artifact["size_in_bytes"] ?? 0;
  const runId = table(artifact["workflow_run"])["id"];
  if (artifact["expired"] || typeof size !== "number" || size > 65536) return false;
  if (typeof runId !== "number") return false;
  const run = table(source.json(`repos/${repository}/actions/runs/${runId}`));
  if (!trustedContentRun(run, repository, expected, hashOf)) return false;
  return deepEqual(downloadReceipt(source, String(runId), contentArtifactName(expected)), expected);
}

/**
 * Find a verified run whose source content hash equals `expected.content_hash`
 * (recomputed locally from git via `hashOf`, never trusted from artifact JSON).
 */
export function findContentValidation(
  expected: ContentReceipt,
  repository: string,
  hashOf: (sha: string) => string | undefined,
  source = ghSource(repository),
): number | undefined {
  const path = `repos/${repository}/actions/artifacts?name=${contentArtifactName(expected)}&per_page=100`;
  const artifacts = list(table(source.json(path))["artifacts"]).map(table);
  const found = artifacts.find((artifact) =>
    matchesContent(artifact, expected, repository, hashOf, source),
  );
  return found === undefined ? undefined : Number(table(found["workflow_run"])["id"]);
}

/** Whether an earlier verified run already qualified this exact Rune source content. */
export function alreadyValidatedContent(
  receipt: ContentReceipt,
  repository: string,
  hashOf: (sha: string) => string | undefined,
): boolean {
  try {
    const run = findContentValidation(receipt, repository, hashOf);
    if (run !== undefined) {
      console.error(`Identical Rune content already validated by workflow run ${run}`);
    }
    return run !== undefined;
  } catch (error) {
    console.error(`Content validation receipt unavailable; running checks: ${describe(error)}`);
    return false;
  }
}
