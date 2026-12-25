// Rebuild the CLI for a green commit when its inputs have changed since the
// commit its channel publishes.
import { writeOutputs } from "../lib/actions.ts";
import { describe, Failure } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { Classifier } from "../routing/classify.ts";
import { diffPaths } from "../routing/detect.ts";
import { matchesAny } from "../routing/routes.ts";
import type { CommitChannel } from "./manifest.ts";
import { publishedSha } from "./release-manifest.ts";

/** Release plumbing that the classifier sees as compile-free. */
const BUILDERS = [
  // The desktop app, published from the same commit.
  ".github/workflows/desk-build.yml",
  "{blood/desktop,packaging/blood-desktop}/**",
  "tools/src/blood/desk.ts",
  ".github/workflows/build-cli.yml",
  "packaging/{build-release-binaries,pack-release,check-binary-portability}.sh",
  "packaging/{make-server-app,sign-macos-desktop}.sh",
  "packaging/setup-linux-release-userspace.sh",
  ".github/actions/blood-engine/**",
  ".config/blood-toolchain.json",
  "blood/{client,ghostty}/**",
  "tools/src/dev/blood-client.ts",
];

/** Why the CLI needs a build, or undefined when `paths` cannot change it. */
export function reason(paths: readonly string[]): string | undefined {
  const builder = paths.find((path) => matchesAny(path, BUILDERS));
  if (builder !== undefined) return `${builder} changed`;
  const { needed } = new Classifier().classify(paths);
  return needed.has("phux") || needed.has("native") ? "its sources changed" : undefined;
}

/** Whether the CLI advances to SHA; older or divergent CI completions never roll it back. */
export function needsBuild(previous: string, sha: string, cwd = ROOT): boolean {
  if (previous === sha) return log("already published", false);
  try {
    git(["cat-file", "-e", `${previous}^{commit}`], cwd);
  } catch {
    return log("no usable previous commit", true);
  }
  if (!advances(previous, sha, cwd)) {
    return log("candidate does not advance the published commit", false);
  }
  let why: string | undefined;
  try {
    why = reason(diffPaths(previous, sha, cwd));
  } catch (error) {
    return log(`classification failed: ${describe(error)}`, true);
  }
  return log(why ?? "unchanged", why !== undefined);
}

/** Main is linear, but its CI jobs can finish in any order. */
function advances(previous: string, sha: string, cwd: string): boolean {
  try {
    return git(["merge-base", previous, sha], cwd).trim() === previous;
  } catch (error) {
    console.error(`Cannot establish forward history: ${describe(error)}`);
    return false;
  }
}

function log(why: string, build: boolean): boolean {
  console.error(`phux: ${why}`);
  return build;
}

/** next.yml's gate: channel and SHA in, the `phux` boolean out. */
export function main(channel: CommitChannel, sha: string): number {
  if (!/^[0-9a-f]{40}$/.test(sha)) throw new Failure(`not a git SHA: ${sha}`);
  writeOutputs({
    sha,
    phux: needsBuild(publishedSha(channel), sha),
  });
  return 0;
}
