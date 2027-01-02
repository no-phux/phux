// Rebuild the CLI for a green commit when its inputs have changed since the
// commit its channel publishes.
import { writeOutputs } from "../lib/actions.ts";
import { describe, Failure } from "../lib/command.ts";
import { git, isAncestor } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { Classifier } from "../routing/classify.ts";
import { diffPaths } from "../routing/detect.ts";
import { matchesAny } from "../routing/routes.ts";
import type { CommitChannel } from "./manifest.ts";
import { publishedSha } from "./release-manifest.ts";

/** Release plumbing that the classifier sees as compile-free. */
const BUILDERS = [
  ".github/workflows/build-{cli,edge}.yml",
  "packaging/{build-release-binaries,pack-release,check-binary-portability,linux-sysroot}.sh",
  "packaging/{make-server-app,sign-macos-desktop}.sh",
  "packaging/setup-linux-release-userspace.sh",
  ".github/actions/blood-engine/**",
  ".config/{blood-toolchain,lua,sqlite}.json",
  // The packages that blood/cli is made of.
  "blood/{agents,chat,cli,client,config,document,edge,engine,inside,lua,machine,mail,mission,opencode,page}/**",
  "blood/{plugin,server,share,shipped,state,store,terminal,tile,web,window,wire,words}/**",
  "tools/src/dev/blood*.ts",
  "clients/rune/assets/fonts/JetBrainsMono*",
  "tools/src/blood/{carried,desk,edge-build,sources,web-app}.ts",
  "tools/src/release/build-name.ts",
  // Beside it in the archive.
  "THIRD-PARTY-NOTICES.md",
];

/** They need phux or lie beside its parts; none is in it. */
const TESTS = ["crates/*/tests/**", "blood/**/*{_tests.blood,.test.ts}"];

/** Why the CLI needs a build, or undefined when `paths` cannot change it. */
export function reason(paths: readonly string[]): string | undefined {
  const product = paths.filter((path) => !matchesAny(path, TESTS));
  const builder = product.find((path) => matchesAny(path, BUILDERS));
  if (builder !== undefined) return `${builder} changed`;
  // Of no path at all the classifier asks for everything.
  if (product.length === 0 && paths.length > 0) return undefined;
  const { needed } = new Classifier().classify(product);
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
  if (!isAncestor(previous, sha, cwd)) {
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

function log(why: string, build: boolean): boolean {
  console.error(`phux: ${why}`);
  return build;
}

/** blood.yml's gate: channel and SHA in, the `phux` boolean out. */
export function main(channel: CommitChannel, sha: string): number {
  if (!/^[0-9a-f]{40}$/.test(sha)) throw new Failure(`not a git SHA: ${sha}`);
  writeOutputs({
    sha,
    phux: needsBuild(publishedSha(channel), sha),
  });
  return 0;
}
