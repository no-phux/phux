// Whether blood.yml builds the desktop app for a commit of BLOOD: only when something in it has changed
// since the last app that was built. Until then the last one stays as it is.
import { writeOutputs } from "../lib/actions.ts";
import { describe, Failure } from "../lib/command.ts";
import { api } from "../lib/github.ts";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { list, str, table } from "../lib/value.ts";
import { diffPaths } from "../routing/detect.ts";
import { matchesAny } from "../routing/routes.ts";
import { publishedSha } from "./release-manifest.ts";

const SHA = /^[0-9a-f]{40}$/;
/** What the app is made of, and what packs it. */
const APP = [
  "blood/{desktop,client,ghostty,engine}/**",
  "packaging/blood-desktop/**",
  "packaging/sign-macos-desktop.sh",
  ".config/blood-toolchain.json",
  ".github/workflows/desk-{build,proof}.yml",
  ".github/actions/{blood-engine,wgpu-native}/**",
  "tools/src/blood/desk*.ts",
  "tools/src/dev/blood*.ts",
];
/** Our own tests are in the app's folders, and not in the app. */
const NOT_APP = ["**/*_tests.blood", "**/*.md", "blood/desktop/scripts/**"];

/** The first of `paths` that changes the app. */
export function appChange(paths: readonly string[]): string | undefined {
  return paths.find((path) => matchesAny(path, APP) && !matchesAny(path, NOT_APP));
}

/** The commits of BLOOD that a Mac app was built from, newest first, out of the API's artifacts. */
export function builtFrom(answer: unknown): string[] {
  return list(table(answer)["artifacts"]).flatMap((each) => {
    const run = table(table(each)["workflow_run"]);
    const sha = str(run["head_sha"]);
    const isOwn =
      run["repository_id"] !== undefined && run["repository_id"] === run["head_repository_id"];
    const isKept = isOwn && run["head_branch"] === "BLOOD" && table(each)["expired"] === false;
    return isKept && sha !== undefined && SHA.test(sha) ? [sha] : [];
  });
}

/** Where the app is published, that one counts: an app that was only tried is on nobody's machine. */
function lastBuilt(isPublished: boolean): string[] {
  if (isPublished) {
    return [publishedSha("blood", "phux-blood")].filter((sha) => SHA.test(sha));
  }
  const repository = process.env["GITHUB_REPOSITORY"] ?? "no-phux/phux";
  const query = "name=desk-aarch64-apple-darwin&per_page=50";
  return builtFrom(api.json(`repos/${repository}/actions/artifacts?${query}`));
}

function isBelow(older: string, sha: string): boolean {
  try {
    git(["merge-base", "--is-ancestor", older, sha], ROOT);
    return true;
  } catch {
    return false;
  }
}

function why(sha: string, isPublished: boolean): string | undefined {
  try {
    const last = lastBuilt(isPublished).find((each) => isBelow(each, sha));
    if (last === undefined) return "no earlier app";
    const change = appChange(diffPaths(last, sha));
    if (change === undefined) console.error(`the app of ${last} stays`);
    return change === undefined ? undefined : `${change} changed since ${last}`;
  } catch (error) {
    return `the last app was not found: ${describe(error)}`;
  }
}

/** For blood.yml's `plan`: whether SHA needs an app of its own. */
export function main(sha: string, isPublished: boolean): number {
  if (!SHA.test(sha)) throw new Failure(`not a git SHA: ${sha}`);
  const reason = why(sha, isPublished);
  if (reason !== undefined) console.error(`the app is built: ${reason}`);
  writeOutputs({ desk: reason !== undefined });
  return 0;
}
