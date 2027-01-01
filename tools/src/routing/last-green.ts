// What a push to main is planned from.
//
// A run that was cancelled, was red or gave way to a newer one has proven nothing, so the next push looks at its
// changes too: everything since the last commit of main on which the same workflow was green.
import { git, isAncestor, show } from "../lib/git.ts";
import { api, type Api } from "../lib/github.ts";
import { ROOT } from "../lib/repo.ts";
import { list, str, table } from "../lib/value.ts";

/** A commit without this file was planned from its own push alone, so its green run may have left something out. */
const SINCE = "tools/src/routing/last-green.ts";

const isProven = (sha: string, before: string, cwd: string): boolean =>
  isAncestor(sha, before, cwd) && show(sha, SINCE, cwd) !== undefined;

/** The newest commit up to BEFORE that WORKFLOW, a file's name, passed as a push to main. */
export function lastGreen(
  workflow: string,
  repository: string,
  before: string,
  github: Pick<Api, "json"> = api,
  cwd = ROOT,
): string | undefined {
  const query = "branch=main&event=push&status=success&per_page=100";
  const found = table(
    github.json(`repos/${repository}/actions/workflows/${workflow}/runs?${query}`),
  );
  const green = list(found["workflow_runs"])
    .map((run) => str(table(run)["head_sha"]) ?? "")
    .filter((sha) => /^[0-9a-f]{40}$/.test(sha) && isProven(sha, before, cwd));
  const behind = (sha: string) => Number(git(["rev-list", "--count", `${sha}..${before}`], cwd));
  return green.toSorted((a, b) => behind(a) - behind(b))[0];
}
